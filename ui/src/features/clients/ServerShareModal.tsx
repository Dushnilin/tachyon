import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { IconCopy, IconDownload } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { Select } from '../../components/Select';
import { qrSvgDataUri } from '../../helpers/qr';
import { tr } from '../../i18n';
import { useAppSelector } from '../../store/appStore';
import { showToast } from '../../store/toastStore';
import { asNumber, asString } from '../dashboard/helpers';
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

  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [data, setData] = useState<JsonRecord | null>(null);
  const [selectedHost, setSelectedHost] = useState('');
  const [awgVersion, setAwgVersion] = useState('2.0');
  const [zoomOpen, setZoomOpen] = useState(false);
  const [qrMode, setQrMode] = useState<'uri' | 'conf' | 'vpn' | 'token'>(
    isWg ? 'conf' : 'uri',
  );

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError('');
    endpoints.servers
      .share({ id: serverId })
      .then((res) => {
        if (!active) return;
        setData(res);
        if (asString(res.awg_version)) {
          setAwgVersion(asString(res.awg_version));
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
  }, [serverId, isFptn]);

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
    pushHost(asString(data?.public_host), `${tr('Публичный', 'Public')}: ${asString(data?.public_host)}`);
    pushHost(asString(sysInfo.wan_ip), `WAN IPv4: ${asString(sysInfo.wan_ip)}`);
    pushHost(asString(sysInfo.ddns_host), `DDNS: ${asString(sysInfo.ddns_host)}`);
    pushHost(asString(sysInfo.lan_ip), `LAN: ${asString(sysInfo.lan_ip)}`);
    pushHost(asString(sysInfo.wan6_ip), `IPv6: ${asString(sysInfo.wan6_ip)}`);
    if (typeof window !== 'undefined' && window.location?.hostname) {
      pushHost(window.location.hostname, `${tr('Текущий хост', 'Current host')}: ${window.location.hostname}`);
    }
    return out;
  }, [data, sysInfo]);

  const effectiveHost = selectedHost || hostChoices[0]?.value || '';
  const showCgnatWarn = Boolean(effectiveHost && isPrivateOrCgnatIp(effectiveHost));
  const uri = selectedHost ? replaceUriHost(rawUri, selectedHost) : rawUri;
  const wgConf = selectedHost ? replaceWgEndpointHost(rawWgConf, selectedHost) : rawWgConf;
  const vpnUri = rawVpnUri || (isAwg && uri.startsWith('vpn://') ? uri : '');
  const fptnToken = rawFptnToken || (isFptn && uri.startsWith('fptn:') ? uri : '');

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
  const listenPort = asNumber(data?.listen_port, 0);
  const endpointText = effectiveHost ? (listenPort > 0 ? `${effectiveHost}:${listenPort}` : effectiveHost) : '—';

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
                <span class="fkp-server-info-modal__detail-value fkp-server-info-modal__badge">{getProtocolLabel(normProto)}</span>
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
                    ? tr('Клиенты подключаются через ваш Tailscale tailnet — отдельная URI-ссылка не требуется.', 'Clients connect via your Tailscale tailnet — no standalone URI link is required.')
                    : tr('Параметры подключения задаются вручную согласно вашему custom JSON inbound.', 'Client connection parameters follow your custom JSON inbound definition.')}
                </span>
              </div>
            )}

            {showCgnatWarn && (
              <div class="fkp-server-info-modal__warning" role="status" data-share-cgnat-warn="true">
                {tr(
                  'Выбран частный или CGNAT IP-адрес. Внешние клиенты из интернета не смогут подключиться напрямую — укажите публичный IP или DDNS.',
                  'Selected address is private or CGNAT. External internet clients cannot reach it directly — choose a public IP or DDNS hostname.',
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
                <div class="ty-row" style={{ gap: '8px', alignItems: 'center', flexWrap: 'wrap' }}>
                  <label class="fkp-server-info-modal__detail-label" for="ty-share-awg-ver">
                    {tr('Версия AmneziaWG', 'AmneziaWG version')}
                  </label>
                  <Select
                    id="ty-share-awg-ver"
                    value={awgVersion}
                    options={(['2.0', '3.0', '3.1'] as const).map((v) => ({ value: v, label: `AWG ${v}` }))}
                    onChange={setAwgVersion}
                  />
                  {awgVersion !== '2.0' && (
                    <span class="badge badge-warn">
                      {tr(`Требуется клиент с поддержкой AWG ${awgVersion}`, `Requires AWG ${awgVersion}-compatible client`)}
                    </span>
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
            <span class="fkp-server-info-modal__qr-hint">{serverLabel}</span>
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
