import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { IconCopy, IconDownload } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { Select } from '../../components/Select';
import { qrSvgDataUri } from '../../helpers/qr';
import { tr } from '../../i18n';
import { useAppSelector } from '../../store/appStore';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { entityId } from '../routes/types';
import { copyToClipboard, downloadTextFile, getProtocolLabel } from './types';

export interface ServerShareModalProps {
  serverId: string;
  serverLabel: string;
  protocol: string;
  onClose: () => void;
}

function isPrivateOrCgnatIp(host: string): boolean {
  const clean = host.trim().replace(/^\[|\]$/g, '');
  const parts = clean.split('.').map((p) => Number(p));
  if (parts.length !== 4 || parts.some((n) => !Number.isInteger(n) || n < 0 || n > 255)) {
    return false;
  }
  const [a, b] = parts;
  if (a === 10 || a === 127) return true;
  if (a === 172 && b >= 16 && b <= 31) return true;
  if (a === 192 && b === 168) return true;
  if (a === 100 && b >= 64 && b <= 127) return true;
  return false;
}

function replaceUriHost(rawUri: string, nextHost: string): string {
  const cleanHost = nextHost.trim();
  if (!rawUri || !cleanHost) return rawUri;
  const formattedHost =
    cleanHost.includes(':') && !cleanHost.startsWith('[') ? `[${cleanHost}]` : cleanHost;
  try {
    const parsed = new URL(rawUri);
    parsed.hostname = formattedHost;
    return parsed.toString();
  } catch {
    return rawUri;
  }
}

function replaceWgEndpointHost(rawConf: string, nextHost: string): string {
  const cleanHost = nextHost.trim();
  if (!rawConf || !cleanHost) return rawConf;
  return rawConf.replace(/^(Endpoint\s*=\s*)(\[[^\]]+\]|[^:\s]+)(:\d+)?/m, (_m, prefix: string, _old: string, portPart = '') => {
    const fmt = cleanHost.includes(':') && !cleanHost.startsWith('[') ? `[${cleanHost}]` : cleanHost;
    return `${prefix}${fmt}${portPart}`;
  });
}

const AWG_V1_STRIP_KEYS = new Set([
  'S3',
  'S4',
  'I1',
  'I2',
  'I3',
  'I4',
  'I5',
  'J1',
  'J2',
  'J3',
  'ITime',
  'HeaderProtectionKey',
  'ContentPaddingAddition',
  'RandomTrailers',
  'DisableCookies',
  'RekeyAfterTime',
  'RekeyTimeout',
  'RejectAfterTime',
  'KeepaliveTimeout',
  'MaxHandshakeAttempts',
]);

const AWG_WG_STRIP_KEYS = new Set([
  'Jc',
  'Jmin',
  'Jmax',
  'S1',
  'S2',
  'H1',
  'H2',
  'H3',
  'H4',
  ...AWG_V1_STRIP_KEYS,
]);

const AWG_V2_STRIP_KEYS = new Set([
  'HeaderProtectionKey',
  'ContentPaddingAddition',
  'RandomTrailers',
  'DisableCookies',
  'RekeyAfterTime',
  'RekeyTimeout',
  'RejectAfterTime',
  'KeepaliveTimeout',
  'MaxHandshakeAttempts',
]);

const AWG_V30_STRIP_KEYS = new Set([
  'RandomTrailers',
  'DisableCookies',
  'RekeyAfterTime',
  'RekeyTimeout',
  'RejectAfterTime',
  'KeepaliveTimeout',
  'MaxHandshakeAttempts',
]);

function rebuildWgConfForVersion(
  rawConf: string,
  version: string,
  srvObj?: JsonRecord | null,
): string {
  if (!rawConf) return '';
  const stripSet =
    version === 'wg'
      ? AWG_WG_STRIP_KEYS
      : version === '1.0'
        ? AWG_V1_STRIP_KEYS
        : version === '2.0'
          ? AWG_V2_STRIP_KEYS
          : version === '3.0'
            ? AWG_V30_STRIP_KEYS
            : new Set<string>();

  const lines = rawConf.split(/\r?\n/);
  const out: string[] = [];
  let inInterface = false;
  const presentKeys = new Set<string>();

  const injectMissingV3 = () => {
    if (!inInterface || !srvObj) return;
    if (version === '3.0' || version === '3.1') {
      const hpk = asString(srvObj.awg_header_protection_key).trim();
      if (hpk && hpk !== '[REDACTED]' && !presentKeys.has('HeaderProtectionKey')) {
        out.push(`HeaderProtectionKey = ${hpk}`);
      }
      const cpa = asString(srvObj.awg_content_padding_addition).trim();
      if (cpa && cpa !== '0' && !presentKeys.has('ContentPaddingAddition')) {
        out.push(`ContentPaddingAddition = ${cpa}`);
      }
    }
    if (version === '3.1') {
      if (asBool(srvObj.awg_random_trailers, false) && !presentKeys.has('RandomTrailers')) {
        out.push('RandomTrailers = on');
      }
      if (asBool(srvObj.awg_disable_cookies, false) && !presentKeys.has('DisableCookies')) {
        out.push('DisableCookies = on');
      }
      const timerMap = [
        ['RekeyAfterTime', 'awg_rekey_after_time'],
        ['RekeyTimeout', 'awg_rekey_timeout'],
        ['RejectAfterTime', 'awg_reject_after_time'],
        ['KeepaliveTimeout', 'awg_keepalive_timeout'],
        ['MaxHandshakeAttempts', 'awg_max_handshake_attempts'],
      ] as const;
      for (const [confKey, field] of timerMap) {
        const val = asString(srvObj[field]).trim();
        if (val && val !== '0' && !presentKeys.has(confKey)) {
          out.push(`${confKey} = ${val}`);
        }
      }
    }
  };

  for (const line of lines) {
    const trimmed = line.trim();
    if (trimmed === '[Interface]') {
      inInterface = true;
      out.push(line);
      continue;
    }
    if (trimmed.startsWith('[')) {
      if (inInterface) {
        injectMissingV3();
        inInterface = false;
      }
      out.push(line);
      continue;
    }
    if (inInterface && trimmed.includes('=')) {
      const key = trimmed.split('=', 1)[0].trim();
      if (stripSet.has(key)) {
        continue;
      }
      presentKeys.add(key);
    }
    out.push(line);
  }
  if (inInterface) {
    injectMissingV3();
  }
  return out.join('\n').replace(/\n{3,}/g, '\n\n');
}

function clientAppsForProtocol(proto: string): string[] {
  switch (proto.toLowerCase()) {
    case 'vless':
    case 'vmess':
    case 'trojan':
      return ['v2rayNG', 'Streisand', 'Hiddify', 'NekoBox', 'sing-box'];
    case 'awg':
      return ['AmneziaVPN', 'AmneziaWG'];
    case 'wireguard':
      return ['WireGuard', 'AmneziaVPN'];
    case 'hysteria2':
    case 'tuic':
      return ['Hiddify', 'NekoBox', 'sing-box', 'Shadowrocket'];
    case 'shadowsocks':
      return ['Outline', 'v2rayNG', 'Shadowrocket', 'Hiddify'];
    case 'fptn':
      return ['FPTN Client'];
    case 'mtproto':
      return ['Telegram'];
    default:
      return ['sing-box', 'Clash'];
  }
}

export function ServerShareModal({
  serverId,
  serverLabel,
  protocol,
  onClose,
}: ServerShareModalProps) {
  const normProto = protocol.toLowerCase();
  const isWg = normProto === 'awg' || normProto === 'wireguard';
  const isAwg = normProto === 'awg';
  const isFptn = normProto === 'fptn';
  const isJsonOrTailscale = normProto === 'json_inbound' || normProto === 'tailscale';
  const sysInfo = useAppSelector((s) => s.bootstrap?.system ?? {});
  const servers = useAppSelector((s) => s.store?.servers);
  const srvObj = useMemo(() => {
    if (!Array.isArray(servers)) return null;
    return (
      (servers as JsonRecord[]).find((item) => item && entityId(item) === serverId) ?? null
    );
  }, [servers, serverId]);

  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [data, setData] = useState<JsonRecord | null>(null);
  const [inboundsEnv, setInboundsEnv] = useState<JsonRecord | null>(null);
  const [netEnv, setNetEnv] = useState<JsonRecord | null>(null);
  const [selectedHost, setSelectedHost] = useState('');
  const [awgVersion, setAwgVersion] = useState(() => asString(srvObj?.awg_version) || '2.0');
  const awgVerUserSetRef = useRef(false);
  const [zoomOpen, setZoomOpen] = useState(false);
  const [qrMode, setQrMode] = useState<'uri' | 'conf' | 'vpn' | 'token'>(
    isWg ? 'conf' : 'uri',
  );

  useEffect(() => {
    let active = true;
    const params: Record<string, string> = { id: serverId };
    if (selectedHost.trim()) params.host = selectedHost.trim();
    if (isAwg && awgVersion.trim()) params.awg_version = awgVersion.trim();
    setLoading(true);
    setError('');
    Promise.all([
      endpoints.servers.share(params),
      endpoints.diagnostics.inboundsCheck?.().catch(() => null) ?? Promise.resolve(null),
      endpoints.devices.networkInterfaces?.().catch(() => null) ?? Promise.resolve(null),
    ])
      .then(([res, inbRes, netRes]) => {
        if (!active) return;
        setData(res);
        setInboundsEnv(inbRes);
        setNetEnv(netRes);
        const ver = asString(res.awg_version) || asString(srvObj?.awg_version);
        if (ver && !awgVerUserSetRef.current) {
          setAwgVersion(ver);
        }
        const hasConf = Boolean(asString(res.wg_conf).trim());
        const hasUri = Boolean(asString(res.uri).trim());
        const hasVpn = Boolean(asString(res.vpn_uri || res.amnezia_vpn_uri).trim());
        if (isFptn) setQrMode('uri');
        else if (hasConf) setQrMode('conf');
        else if (hasVpn) setQrMode('vpn');
        else if (hasUri) setQrMode('uri');
      })
      .catch((err) => {
        if (!active) return;
        setError(
          err instanceof Error
            ? err.message
            : tr('Не удалось получить ссылку подписки', 'Failed to load share link'),
        );
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [serverId, isFptn, isAwg, selectedHost, awgVersion]);

  useEffect(() => {
    if (!zoomOpen) return;
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape') {
        ev.preventDefault();
        ev.stopPropagation();
        setZoomOpen(false);
      }
    };
    document.addEventListener('keydown', onKeyDown, true);
    return () => document.removeEventListener('keydown', onKeyDown, true);
  }, [zoomOpen]);

  const rawUri = asString(data?.uri).trim();
  const rawWgConf = asString(data?.wg_conf).trim();
  const rawVpnUri = asString(data?.vpn_uri || data?.amnezia_vpn_uri).trim();
  const rawFptnToken = asString(data?.fptn_token || data?.access_token).trim();
  const rawSubUrl = asString(data?.sub_url).trim();
  const fullSubUrl =
    rawSubUrl && typeof window !== 'undefined' && window.location?.origin
      ? `${window.location.origin}${rawSubUrl}`
      : rawSubUrl;

  const hostChoices = useMemo(() => {
    const out: Array<{ value: string; label: string }> = [];
    const seen = new Set<string>();
    const pushHost = (val: string, label: string) => {
      const clean = val.trim();
      if (!clean || seen.has(clean)) return;
      seen.add(clean);
      out.push({ value: clean, label });
    };
    const backendChoices = Array.isArray(data?.host_choices) ? data.host_choices : [];
    for (const item of backendChoices) {
      if (typeof item === 'string') {
        pushHost(item, item);
      } else if (item && typeof item === 'object') {
        const rec = item as Record<string, unknown>;
        pushHost(asString(rec.value || rec.host), asString(rec.label || rec.value || rec.host));
      }
    }
    pushHost(asString(data?.public_host) || asString(srvObj?.public_host), `${tr('Публичный', 'Public')}: ${asString(data?.public_host) || asString(srvObj?.public_host)}`);
    pushHost(asString(inboundsEnv?.ddns_domain) || asString(sysInfo.ddns_host), `DDNS: ${asString(inboundsEnv?.ddns_domain) || asString(sysInfo.ddns_host)}`);
    pushHost(asString(inboundsEnv?.external_ip), `${tr('Внешний IP', 'External IP')}: ${asString(inboundsEnv?.external_ip)}`);
    pushHost(asString(inboundsEnv?.wan_ip) || asString(sysInfo.wan_ip), `WAN IPv4: ${asString(inboundsEnv?.wan_ip) || asString(sysInfo.wan_ip)}`);
    pushHost(asString(inboundsEnv?.lan_ip) || asString(sysInfo.lan_ip), `LAN: ${asString(inboundsEnv?.lan_ip) || asString(sysInfo.lan_ip)}`);
    pushHost(asString(inboundsEnv?.wan_ipv6) || asString(sysInfo.wan6_ip), `IPv6: ${asString(inboundsEnv?.wan_ipv6) || asString(sysInfo.wan6_ip)}`);
    const netIfaces = Array.isArray(netEnv?.interfaces) ? (netEnv.interfaces as JsonRecord[]) : [];
    for (const iface of netIfaces) {
      if (!iface || iface.up === false) continue;
      const ifName = asString(iface.interface || iface.device);
      const v4 = Array.isArray(iface['ipv4-address']) ? (iface['ipv4-address'] as JsonRecord[]) : [];
      for (const addr of v4) {
        const ip = asString(addr?.address).trim();
        if (ip && !ip.startsWith('127.')) {
          pushHost(ip, `${ifName || 'IF'}: ${ip}`);
        }
      }
    }
    if (typeof window !== 'undefined' && window.location?.hostname) {
      pushHost(window.location.hostname, `${tr('Текущий хост', 'Current host')}: ${window.location.hostname}`);
    }
    return out;
  }, [data, srvObj, inboundsEnv, netEnv, sysInfo]);

  const lanIpNorm = (asString(inboundsEnv?.lan_ip) || asString(sysInfo.lan_ip)).trim().replace(/^\[|\]$/g, '');
  const effectiveHost = selectedHost || hostChoices[0]?.value || '';
  const effectiveHostNorm = effectiveHost.trim().replace(/^\[|\]$/g, '');
  const showCgnatWarn = Boolean(
    effectiveHostNorm &&
      effectiveHostNorm !== lanIpNorm &&
      isPrivateOrCgnatIp(effectiveHostNorm),
  );
  const uri = selectedHost ? replaceUriHost(rawUri, selectedHost) : rawUri;
  const hostAdjustedWgConf = selectedHost ? replaceWgEndpointHost(rawWgConf, selectedHost) : rawWgConf;
  const wgConf = isAwg
    ? rebuildWgConfForVersion(hostAdjustedWgConf, awgVersion, srvObj)
    : hostAdjustedWgConf;
  const vpnUri = rawVpnUri || (isAwg && uri.startsWith('vpn://') ? uri : '');
  const fptnToken = rawFptnToken || (isFptn && uri.startsWith('fptn:') ? uri : '');

  const security = (
    asString(data?.security) ||
    asString(srvObj?.security) ||
    (uri.includes('security=reality') ? 'reality' : uri.startsWith('https://') ? 'tls' : '')
  )
    .trim()
    .toLowerCase();
  const securityLabel =
    security === 'reality' ? 'Reality' : security === 'tls' ? 'TLS' : security ? security.toUpperCase() : '';
  const protocolBadgeText = securityLabel
    ? `${getProtocolLabel(normProto)} + ${securityLabel}`
    : getProtocolLabel(normProto);

  const savedAwgVersion = asString(data?.awg_version) || asString(srvObj?.awg_version) || '2.0';
  const serverHasHpk =
    (savedAwgVersion === '3.0' || savedAwgVersion === '3.1') &&
    (Boolean(asString(srvObj?.awg_header_protection_key).trim()) ||
      /^HeaderProtectionKey\s*=/m.test(rawWgConf));
  const awgVersionWarn = useMemo(() => {
    if (!isAwg) return null;
    if (awgVersion !== savedAwgVersion) {
      if (serverHasHpk && (awgVersion === 'wg' || awgVersion === '1.0' || awgVersion === '2.0')) {
        return tr(
          'Сервер использует HeaderProtectionKey (AWG 3.0/3.1). Конфигурация 1.0/2.0/WG не подключится без изменения настроек сервера.',
          'The server uses HeaderProtectionKey (AWG 3.0/3.1). A 1.0/2.0/WG config will not connect without changing server settings.',
        );
      }
      if ((savedAwgVersion === '2.0' || savedAwgVersion === '1.0' || savedAwgVersion === 'wg') && (awgVersion === '3.0' || awgVersion === '3.1')) {
        return tr(
          'Версия предпросмотра отличается от сохранённой версии сервера. Держите версии AWG сервера и клиента согласованными.',
          'The preview version differs from the saved server version. Keep the server and client AWG versions aligned.',
        );
      }
      return null;
    }
    if (awgVersion === '3.0' || awgVersion === '3.1') {
      return tr(
        'AmneziaWG 3.0/3.1 использует HeaderProtectionKey и требует клиент AmneziaWG 3.1+. Старые приложения AmneziaWG 2.0 не смогут подключиться, пока версия сервера не переключена на 2.0.',
        'AmneziaWG 3.0/3.1 uses HeaderProtectionKey and requires an AmneziaWG 3.1+ mobile/desktop client. Legacy AmneziaWG 2.0 apps will fail to connect unless you switch the server version to 2.0.',
      );
    }
    return null;
  }, [isAwg, awgVersion, savedAwgVersion, serverHasHpk]);

  const showCertPinWarn =
    (normProto === 'hysteria2' &&
      Boolean(uri) &&
      !uri.includes('pinSHA256=') &&
      !asString(data?.tls_certificate_sha256) &&
      data?.certificate_pin_expected !== false) ||
    (normProto === 'fptn' &&
      !asString(data?.tls_certificate_md5) &&
      ((Boolean(uri) && !uri.includes('md5=')) || asBool(data?.certificate_pin_expected, false)));

  const activeQrText =
    qrMode === 'conf' && wgConf
      ? wgConf
      : qrMode === 'vpn' && vpnUri
        ? vpnUri
        : qrMode === 'token' && fptnToken
          ? fptnToken
          : uri || wgConf || vpnUri;
  const qrSrc = activeQrText ? qrSvgDataUri(activeQrText) : '';
  const compatibleApps = clientAppsForProtocol(normProto);
  const listenPort =
    asNumber(data?.listen_port, 0) ||
    asNumber(srvObj?.public_port, 0) ||
    asNumber(srvObj?.listen_port, 0);
  const endpointText = effectiveHost ? (listenPort > 0 ? `${effectiveHost}:${listenPort}` : effectiveHost) : '—';
  const pacHost = effectiveHost || 'router';
  const pacPort = listenPort || 443;
  const pacCode = `function FindProxyForURL(url, host) {\n  return "HTTPS ${pacHost}:${pacPort}";\n}`;
  const pacUrl = `data:application/x-ns-proxy-autoconfig;charset=utf-8,${encodeURIComponent(pacCode)}`;

  const handleCopy = (value: string, msg: string) => {
    void copyToClipboard(value).then((ok) =>
      showToast(ok ? msg : tr('Не удалось скопировать', 'Copy failed'), ok ? 'success' : 'error'),
    );
  };

  return (
    <div class="fkp-server-info-modal">
      {loading && (
        <div class="ty-muted">{tr('Формирование ссылки и QR-кода...', 'Generating link and QR...')}</div>
      )}

      {error && (
        <div class="ty-form-row__error" role="alert">
          {error}
        </div>
      )}

      {!loading && !error && (
        <div class="fkp-server-info-modal__container">
          <div class="fkp-server-info-modal__qr-col">
            {((uri && wgConf) || (isAwg && (wgConf || vpnUri)) || (isFptn && fptnToken)) && (
              <div class="ty-row" style={{ gap: '6px', justifyContent: 'center', flexWrap: 'wrap' }}>
                {wgConf && (
                  <button
                    type="button"
                    class={`btn btn-sm ${qrMode === 'conf' ? 'btn-primary' : ''}`}
                    onClick={() => setQrMode('conf')}
                  >
                    .conf
                  </button>
                )}
                {isAwg && vpnUri && (
                  <button
                    type="button"
                    class={`btn btn-sm ${qrMode === 'vpn' ? 'btn-primary' : ''}`}
                    data-share-mode-vpn="true"
                    onClick={() => setQrMode('vpn')}
                  >
                    vpn://
                  </button>
                )}
                {uri && (
                  <button
                    type="button"
                    class={`btn btn-sm ${qrMode === 'uri' ? 'btn-primary' : ''}`}
                    onClick={() => setQrMode('uri')}
                  >
                    {isFptn ? tr('QR: Ссылка', 'QR: Link') : 'URI'}
                  </button>
                )}
                {isFptn && fptnToken && (
                  <button
                    type="button"
                    class={`btn btn-sm ${qrMode === 'token' ? 'btn-primary' : ''}`}
                    data-share-mode-token="true"
                    onClick={() => setQrMode('token')}
                  >
                    {tr('QR: Токен', 'QR: Token')}
                  </button>
                )}
              </div>
            )}

            {qrSrc && (
              <>
                <div class="fkp-server-info-modal__qr-card">
                  <img
                    class="fkp-server-info-modal__qr-image"
                    src={qrSrc}
                    alt="QR"
                    title={tr('Нажмите для увеличения', 'Click to enlarge')}
                    onClick={() => setZoomOpen(true)}
                  />
                </div>
                <p class="fkp-server-info-modal__qr-hint">
                  {tr('Нажмите на QR-код для увеличения', 'Click QR code to enlarge')}
                </p>
                {isAwg && (
                  <p class="fkp-server-info-modal__qr-hint" data-awg-qr-format-hint="true">
                    {qrMode === 'vpn'
                      ? tr('Только для AmneziaVPN (не поддерживается в AmneziaWG)', 'For AmneziaVPN app only (not supported in AmneziaWG)')
                      : tr('Для приложений AmneziaWG / WireGuard (.conf)', 'For AmneziaWG / WireGuard apps (.conf)')}
                  </p>
                )}
              </>
            )}

            {compatibleApps.length > 0 && (
              <div class="ty-row" style={{ gap: '4px', flexWrap: 'wrap', justifyContent: 'center' }}>
                {compatibleApps.map((app) => (
                  <span key={app} class="fkp-server-info-modal__badge">
                    {app}
                  </span>
                ))}
              </div>
            )}
          </div>

          <div class="fkp-server-info-modal__details-col">
            <div class="fkp-server-info-modal__details-grid">
              <div class="fkp-server-info-modal__detail-item">
                <span class="fkp-server-info-modal__detail-label">{tr('Имя сервера', 'Server name')}</span>
                <span class="fkp-server-info-modal__detail-value fkp-server-info-modal__detail-value--title">{serverLabel}</span>
              </div>
              <div class="fkp-server-info-modal__detail-item">
                <span class="fkp-server-info-modal__detail-label">{tr('Тип', 'Type')}</span>
                <span class="fkp-server-info-modal__detail-value fkp-server-info-modal__badge" data-share-proto-badge="true">{protocolBadgeText}</span>
              </div>
              <div class="fkp-server-info-modal__detail-item">
                <span class="fkp-server-info-modal__detail-label">{tr('Адрес', 'Address')}</span>
                <span class="fkp-server-info-modal__detail-value fkp-server-info-modal__detail-value--mono">{endpointText}</span>
              </div>
            </div>

            {isJsonOrTailscale && (
              <div class="fkp-server-info-modal__details-grid" data-server-share-special={normProto}>
                <strong>
                  {normProto === 'tailscale'
                    ? tr('Подключение через Tailscale', 'Tailscale Mesh Access')
                    : tr('Пользовательский inbound JSON', 'Custom inbound JSON')}
                </strong>
                <span class="ty-muted" style={{ fontSize: '12px' }}>
                  {normProto === 'tailscale'
                    ? tr('Подключение через Tailscale tailnet — URI не требуется.', 'Connect via Tailscale tailnet — no URI required.')
                    : tr('Параметры задаются по вашему custom JSON inbound.', 'Connection params follow your custom JSON inbound.')}
                </span>
              </div>
            )}

            {showCgnatWarn && (
              <div class="fkp-server-info-modal__warning" role="status" data-share-cgnat-warn="true">
                {tr(
                  'Частный/CGNAT IP недоступен из интернета — укажите публичный IP или DDNS.',
                  'Private/CGNAT IP is unreachable from the internet — use public IP or DDNS.',
                )}
              </div>
            )}

            <div class="fkp-server-info-modal__link-section">
              {hostChoices.length > 0 && (
                <>
                  <label class="fkp-server-info-modal__detail-label" for="ty-share-host">
                    {tr('Адрес роутера', 'Router address')}
                  </label>
                  <Select
                    id="ty-share-host"
                    value={effectiveHost}
                    options={hostChoices}
                    onChange={(next) => setSelectedHost(next)}
                  />
                </>
              )}

              {isAwg && (
                <div class="ty-stack" style={{ gap: '6px' }}>
                  <div class="ty-row" style={{ gap: '8px', alignItems: 'center', flexWrap: 'wrap' }}>
                    <label class="fkp-server-info-modal__detail-label" for="ty-share-awg-ver">
                      {tr('Версия AmneziaWG', 'AmneziaWG version')}
                    </label>
                    <Select
                      id="ty-share-awg-ver"
                      value={awgVersion}
                      options={[
                        { value: '2.0', label: 'AmneziaWG 2.0' },
                        { value: '1.0', label: 'AmneziaWG 1.0' },
                        { value: '3.0', label: 'AmneziaWG 3.0' },
                        { value: '3.1', label: 'AmneziaWG 3.1' },
                        { value: 'wg', label: 'WireGuard' },
                      ]}
                      onChange={(next) => {
                        awgVerUserSetRef.current = true;
                        setAwgVersion(next);
                      }}
                    />
                  </div>
                  {awgVersionWarn && (
                    <div class="fkp-server-info-modal__warning" role="status" data-share-awg-warn="true">
                      {awgVersionWarn}
                    </div>
                  )}
                </div>
              )}

              {showCertPinWarn && (
                <div class="fkp-server-info-modal__warning" role="status" data-share-cert-pin-warn="true">
                  {tr(
                    'Отпечаток сертификата (pin) недоступен. Примените настройки или перезапустите сервер для генерации сертификата по умолчанию, затем откройте окно снова.',
                    'Certificate pin is unavailable. Apply or restart the server to generate the default certificate, then open this dialog again.',
                  )}
                </div>
              )}

              {uri && (
                <>
                  <span class="fkp-server-info-modal__detail-label">{tr('Ссылка подключения', 'Client URI')}</span>
                  <textarea class="fkp-server-info-modal__link" rows={2} readOnly value={uri} />
                  <button
                    type="button"
                    class="btn btn-sm fkp-server-info-modal__copy-btn"
                    onClick={() => handleCopy(uri, tr('Ссылка скопирована', 'URI copied'))}
                  >
                    <IconCopy size={13} />
                    <span>{tr('Копировать', 'Copy')}</span>
                  </button>
                </>
              )}

              {isFptn && fptnToken && (
                <>
                  <span class="fkp-server-info-modal__detail-label">{tr('Токен FPTN', 'FPTN Token')}</span>
                  <textarea class="fkp-server-info-modal__link" rows={3} readOnly value={fptnToken} />
                  <button
                    type="button"
                    class="btn btn-sm fkp-server-info-modal__copy-btn"
                    onClick={() => handleCopy(fptnToken, tr('Токен скопирован', 'Token copied'))}
                  >
                    <IconCopy size={13} />
                    <span>{tr('Копировать токен', 'Copy token')}</span>
                  </button>
                </>
              )}

              {isAwg && vpnUri && (
                <>
                  <span class="fkp-server-info-modal__detail-label">AmneziaVPN (vpn://)</span>
                  <textarea class="fkp-server-info-modal__link" rows={3} readOnly value={vpnUri} />
                  <button
                    type="button"
                    class="btn btn-sm fkp-server-info-modal__copy-btn"
                    onClick={() => handleCopy(vpnUri, tr('vpn:// скопирована', 'vpn:// copied'))}
                  >
                    <IconCopy size={13} />
                    <span>{tr('Копировать vpn://', 'Copy vpn://')}</span>
                  </button>
                </>
              )}

              {fullSubUrl && (
                <>
                  <span class="fkp-server-info-modal__detail-label">{tr('URL общей подписки', 'Subscription URL')}</span>
                  <textarea class="fkp-server-info-modal__link" rows={2} readOnly value={fullSubUrl} />
                  <button
                    type="button"
                    class="btn btn-sm fkp-server-info-modal__copy-btn"
                    onClick={() => handleCopy(fullSubUrl, tr('URL подписки скопирован', 'Subscription URL copied'))}
                  >
                    <IconCopy size={13} />
                    <span>{tr('Копировать', 'Copy')}</span>
                  </button>
                </>
              )}

              {wgConf && (
                <>
                  <span class="fkp-server-info-modal__detail-label">{tr('Конфигурация (.conf)', 'Config (.conf)')}</span>
                  <textarea class="fkp-server-info-modal__link" rows={5} readOnly value={wgConf} />
                  <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                    <button
                      type="button"
                      class="btn btn-sm btn-primary fkp-server-info-modal__copy-btn"
                      onClick={() => downloadTextFile(`tachyon-${serverId}.conf`, wgConf)}
                    >
                      <IconDownload size={13} />
                      <span>{tr('Скачать .conf', 'Download .conf')}</span>
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm fkp-server-info-modal__copy-btn"
                      onClick={() => handleCopy(wgConf, tr('Конфиг скопирован', 'Config copied'))}
                    >
                      <IconCopy size={13} />
                      <span>{tr('Копировать .conf', 'Copy .conf')}</span>
                    </button>
                  </div>
                </>
              )}

              {(normProto === 'http' || normProto === 'mixed') && security === 'tls' && (
                <div class="ty-device-card" data-share-pac-block="true" style={{ marginTop: '6px' }}>
                  <strong style={{ fontSize: '12.5px' }}>
                    {tr('HTTPS Forward Proxy (PAC)', 'HTTPS Forward Proxy (PAC)')}
                  </strong>
                  <pre class="mono" style={{ margin: 0, whiteSpace: 'pre-wrap', fontSize: '11px' }}>
                    {pacCode}
                  </pre>
                  <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                    <button
                      type="button"
                      class="btn btn-sm"
                      data-copy-pac-snippet="true"
                      onClick={() => handleCopy(pacCode, tr('PAC-скрипт скопирован', 'PAC snippet copied'))}
                    >
                      <IconCopy size={13} />
                      <span>{tr('Копировать PAC-скрипт', 'Copy PAC snippet')}</span>
                    </button>
                    <button
                      type="button"
                      class="btn btn-sm"
                      data-copy-pac-url="true"
                      onClick={() => handleCopy(pacUrl, tr('PAC URL скопирован', 'PAC URL copied'))}
                    >
                      <IconCopy size={13} />
                      <span>{tr('Копировать PAC URL', 'Copy PAC URL')}</span>
                    </button>
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>
      )}

      {zoomOpen && qrSrc && (
        <div
          class="fkp-server-qr-zoom-overlay"
          role="dialog"
          aria-modal="true"
          onClick={() => setZoomOpen(false)}
        >
          <div class="fkp-server-qr-zoom-card" onClick={(ev) => ev.stopPropagation()}>
            <img class="fkp-server-qr-zoom-img" src={qrSrc} alt="QR" />
            <span class="fkp-server-info-modal__qr-hint">
              {serverLabel} — {tr('Нажмите в любом месте или Esc для закрытия', 'Click anywhere or press Esc to close')}
            </span>
          </div>
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}
